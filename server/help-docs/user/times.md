# Times

This page is for everyone who tracks time, submits a timesheet or approves other people's time. It covers timers, entries, pay periods, approval, time off, planning and the rules an owner can set.

If your owner has switched the Time module off, Times does not appear. See [Modules](../admin/modules.md).

## The tabs

The Times page has two groups of tabs, split by a divider: your own time first, then your team's. Some depend on your role.

| Tab | What it is for | Who sees it |
|---|---|---|
| Track | Start and stop timers, add entries, see today against your daily goal | Everyone |
| Calendar | Your entries laid out by day | Everyone |
| Timesheet | Your two-week pay period, with a row for each task | Everyone |
| Time off | Your balance, requests and a calendar of leave | Everyone |
| My expenses | Claim back what you paid for the company, with the receipt, and follow each claim to Paid | Everyone except contractors. See [Expenses and getting paid](expenses.md) |
| Approvals | Timesheets waiting for you, and a link to time off requests waiting for you | Owners and managers |
| Team | Who on your team is working now and their hours this period | Owners and managers |
| Planning | Booked hours against capacity, six weeks or six months ahead | Everyone, limited to the people you can see |
| Reports | Hours by person, project and period | Everyone, limited to the people you can see |

Payroll is not in Times. Owners and Finance find it in Finance, Payroll, whether or not the Invoicing module is on.

Contractors send their invoices from **Invoices** in the menu, not from Times. See [Contractors](subcontractors.md).

## Timers and entries

Time is always tracked against a board task, so it lands on the right project, client and pay period.

- On **Track**, choose **Start a timer**, pick a task and start. Stop it when you finish. Only one timer runs at a time: starting a new one stops the old one.
- A timer that runs past midnight is split into one entry per day when you stop it (an owner can switch this off).
- You can add an entry by hand with a start, end and note, edit or delete an entry, mark it billable or not, or copy last week's tasks.
- An entry can be up to 24 hours, at least one minute, and you cannot log time more than seven days ahead.
- Entries made from approved time off are filled in for you. You change them in **Time off**, not on the timesheet.

If you leave the computer with a timer running, an idle check asks what to do with the time (web and desktop apps). The default is 10 minutes. Each device can choose 5, 10, 15, 30 or 60 minutes or off. If an owner has turned the idle check off for the workspace, it cannot be turned on per device.

## Pay periods

A pay period is two weeks, Monday to Sunday. The periods are fixed, counted from Monday 5 January 2026, so 9 to 22 November 2026 and 23 November to 6 December 2026 are periods. The pay date is the Friday after the period ends. Capacity is 40 hours a week, 80 hours a period.

## Submit and approval

1. On **Timesheet**, check each day and press submit for the period. You cannot submit a pay period that has not started.
2. The timesheet is locked while it waits. If an owner or manager sends it back, it unlocks with their note and you submit again.
3. When it is approved it stays locked. Changing an approved week means an owner or the approver reopens it.

If your owner requires a description or tags on every entry, submit is refused until each entry has one. If the owner locks old entries, you cannot add or change entries older than the set number of days. Owners are never blocked by that lock.

**Who approves.** Owners decide this in Settings, Approval rules. By default your line manager approves, and an owner can always step in. Owners assign people to a manager in People (the Manager field on a member, or on a contractor's page under People, Contractors). A manager approves only the people assigned to them. People with no manager are approved by owners only, and their submitted timesheets and time off go to the owners. A manager's Approvals tab says whose timesheets they approve; an owner's also lists the people without a manager. Nobody approves their own time: owners do not need approval, so their pay period is approved when they submit it. If there is only one owner, that is the only person who can approve their own time off too.

**Closing.** After a pay period ends, an owner or finance can close it for payroll once every timesheet with hours in it is approved. A closed period cannot be changed. Entries in it are locked for everyone.

**Getting paid.** Once a period is closed, owners and Finance pay each person from Finance, Payroll, with Wise to the bank details you added or by recording a payment made another way. You see your own pay for each closed period, and whether it is paid, in Settings, Account & security, **Pay**. See [Expenses and getting paid](expenses.md).

## Time off

Choose **Request time off** on the Time off tab.

- Types are Annual leave, Sick and Unpaid leave. Annual and sick leave are paid and fill in your timesheet. Unpaid leave only lowers capacity.
- The annual allowance is 25 days, reset on 1 January. A request that needs more than you have left is refused.
- Weekends and England and Wales bank holidays do not count. You can ask for half days at the start or end.
- Only sick leave can start in the past (up to 60 days back). Requests can cover three months at most and be made 18 months ahead.
- Your manager or an owner reviews it. One approval is enough. Managers approve only the time off of the people assigned to them, and owners approve everyone else's, including managers' and anyone without a manager.
- You can cancel a pending request, or approved leave that has not started.

## Planning

Planning shows each person's booked hours against capacity. Booked hours come from the remaining estimates on open tasks, spread over the working days up to their due dates, plus bookings. Capacity is 40 hours a week, lowered by approved leave. Owners and managers can book someone's time for a week. You can book yourself and the people who report to you.

## Rules an owner can set

These are in Settings, Time tracking. They affect what you can do on Times.

| Rule | Effect |
|---|---|
| Description required | Each entry needs a note before you can submit |
| Tags required | The task must have a label |
| Billable by default | New timers and entries start as billable |
| Flag long timers | Entries longer than 6, 8, 10 or 12 hours are flagged as probably forgotten |
| Idle check | Asks about idle time after 5 to 60 minutes |
| Rounding | Typed durations are rounded up, down or to the nearest 5, 6, 10 or 15 minutes. Timers keep their exact time |
| Lock old entries | Members cannot change entries older than 7, 14 or 30 days |
| Weekly goal | Sets the daily goal on Track (the weekly goal divided by five) |
| Deep work | Focus blocks with short and long breaks on Track |
| Reminders | See below |

## Reminders

On workdays at the time an owner sets (15:00 to 18:00, company timezone), people below their daily goal get a reminder. The owner picks the channels: in the app, email and push. Two days before a pay period closes, managers are told about missing timesheets of the people assigned to them; owners hear about people without a manager. Your own notification settings still apply. See [Settings](settings.md).
