# Finance App — Scope

A local-only Mac app that holds the books for a household and every small
business it owns, fed by Plaid, labeled by hand, and able to hand any
accountant a standard year-end package. Replaces QuickBooks. Not a QuickBooks
clone.

Status: v1 built (see [`README.md`](README.md), which also holds the
principles and Plaid findings; where this file and the README disagree, the
README is current). Implemented as scoped, with one change: Gusto pay runs are entered as two numbers (gross wages, employer taxes)
rather than a CSV import, since Gusto's export format isn't guaranteed.

## Decisions

| Topic | Decision |
| --- | --- |
| Platform | Mac only. Tauri + React/TypeScript + SQLite. Single user. |
| Data | Local SQLite file. Export / backup = copy the file + CSV/XLSX dumps. No cloud database. |
| Bank feed | Plaid (your own API keys). Bank CSV import for history Plaid can't reach. |
| New-transaction alerts | Background helper polls Plaid `/transactions/sync` and posts macOS notifications. Banks report to Plaid a few times a day, so alerts lag by hours. |
| Labeling | Manual. Entity defaults from the account. Other fields offer suggestions from our own past labels; nothing applies without a click. |
| Mixed-use cards | Not supported: each account belongs to one book. A mislabeled charge is simply re-labeled. |
| Accounting basis | Cash basis, double-entry under the hood. Standard for businesses our size; what every accountant expects. |
| Cutover | Each book has a start date; opening balances come from the bank (or from the previous software's balance sheet). Household history can go back as far as data exists. |
| Payroll | A payroll provider (e.g. Gusto) runs payroll and files taxes. The app records each pay run (gross wages, employer taxes). |
| AI | Claude via your Anthropic API key. Context = household profile + document library + read-only ledger queries. |
| Invoices | PDF generated locally, opened as a Mail.app draft. Paid by ACH. |

## Entities (separate books)

One household plus any number of businesses, added in Settings:

| Kind | Return | Equity accounts |
| --- | --- | --- |
| S corporation | Form 1120-S + K-1 | Capital contributions, shareholder distributions |
| Partnership | Form 1065 + K-1s | Capital / distributions / contributions per partner |
| Single-member LLC or sole prop | Schedule C on the owners' 1040 | Owner contributions, owner draws |
| Household | Form 1040 | n/a |

The tax treatment picks the equity accounts and tax-line mapping for that
entity. If an assumption is wrong, change the setting, not the data.

## What any accountant needs (the "Accountant Package")

One click per business per year → a folder (and zip) with PDF for reading and
XLSX/CSV for importing into tax software (UltraTax, Lacerte, Drake, ProConnect,
etc.):

1. **Profit & Loss**: annual, with monthly columns and prior-year comparison.
2. **Balance Sheet**: as of 12/31, with prior year-end.
3. **Trial Balance**: every account's ending balance, with account number and
   tax-form line. This is the file accountants import into tax software.
4. **General Ledger**: every entry by account, running balances.
5. **Reconciliation report**: each bank/card account, each month: statement
   ending balance vs. book balance, difference = $0, date reconciled.
6. **Owner equity activity**: contributions and distributions (by partner for
   partnerships).
7. **Payroll summary**: by quarter, tied to the payroll provider's own
   W-2/941/940 reports.
8. **1099 vendor report**: payments to 1099-eligible vendors by bank
   transfer/check (card payments excluded). Threshold $2,000 for payments made
   in 2026 onward ($600 before).
9. **Fixed asset additions**: purchases flagged as equipment, with date, cost,
   description, receipt.
10. **Invoice register + open invoices at 12/31**.
11. **Receipts**: attached files, named by date/vendor/amount.

Household gets a **Tax Summary** instead: charitable giving (with recipient),
IRA contributions per person, HSA, medical, childcare, estimated tax payments
made, and the K-1/Schedule C figures from the business books.

Accountants also post **adjusting journal entries** at year end
(depreciation, corrections). The app has a plain journal-entry screen for
entering them, and a **period lock** so closed years can't be edited by
accident.

## Chart of accounts

Standard numbering, one chart per entity, generated from a template for its tax
treatment. Every account carries a `tax_line` so the trial balance maps
straight onto the return.

| Range | Type | Examples |
| --- | --- | --- |
| 1000s | Assets | Checking, Savings, Accounts receivable, Equipment, Accumulated depreciation |
| 2000s | Liabilities | Each credit card, Payroll liabilities |
| 3000s | Equity | S-corp: Capital stock, Shareholder contributions, Shareholder distributions, Retained earnings. Partnership: Capital / Contributions / Draws per partner. Schedule C: Owner contributions, Owner draws. |
| 4000s | Income | Services, Product sales, Reimbursed passthrough costs |
| 6000s | Expenses | Officer compensation, Wages, Payroll taxes, Contract labor, Software & subscriptions, Hosting & cloud, Advertising, Bank & merchant fees, Legal & professional, Office supplies, Insurance, Meals (50%), Travel, Taxes & licenses, Rent, Utilities, Education, Depreciation |
| 7000s | Other | Interest income, Interest expense |

Labeling picks a category; the app writes the debit/credit lines. The user
never sees "debit" or "credit" unless entering an accountant's journal entry.

## Labeling a transaction

Every new Plaid transaction lands in one **Inbox** across all entities.
Keyboard-first: arrow through, single keys for common choices, Enter to confirm.

| Field | Notes |
| --- | --- |
| Entity | Defaulted from the account. Editable. |
| Type | Expense, Income, Transfer, Card payment, Owner draw/contribution, Payroll, Refund, Ignore. |
| Category | Chart account (business) or budget category (household: groceries, giving, gas, dining, kids, etc.). |
| Client / billable | Client + "pass through on next invoice" flag. At cost by default; optional markup per invoice line. |
| Match | Pair with the other side of a transfer or card payment, including across entities (e.g. business distribution ↔ household checking deposit). Manual pick from a short list of likely candidates. |
| Recurring | None / weekly / biweekly / monthly / quarterly / yearly; feeds the Recurring list. |
| Vendor | Needed for 1099 tracking; vendor holds W-9 info + 1099 flag. |
| Split | One charge across several categories or clients. |
| Note + attachments | Receipt photos/PDFs. |

**Backlog mode**: same screen, filtered to old unlabeled transactions, with
bulk actions ("label these 14 Vercel charges the same").

Edits are always allowed until the period is locked.

## Invoices

- Per-entity invoice numbering (continue from the previous software's last number).
- Clients: name, billing email, address, payment terms (Net 15 default).
- Lines: manual line items + pull in unbilled passthrough expenses for that
  client (marks them billed; un-billing allowed).
- PDF: entity logo/address, line items, passthrough section, totals, ACH
  remittance instructions.
- Status: draft → sent → paid. Paid = manually matched to the incoming ACH
  deposit.
- Cross-entity case: one of your businesses invoices another. Both books live
  here, so each side is labeled in its own entity and the two are matched.

## Payroll

A payroll provider (e.g. Gusto) runs payroll and files payroll taxes and W-2s.
Per pay run, enter gross wages and employer taxes in Books → Payroll. The
provider's bank debits are then matched to that entry instead of being
categorized one by one.

## Stripe

Stripe payouts land in business checking and are split at labeling into gross
sales and Stripe fees. Stripe API import is a later option.

## Personal finance views

- Spending pie: current month, any month, any calendar year. Business and
  household visually distinct; drill into a slice.
- Recurring list: subscriptions, bills, and transfers (checking → savings,
  weekly Roth deposits), with next expected date and "missed" flag.
- Net worth pie + history: Plaid balances and holdings, plus manual assets
  (vehicles, cash, other property) with dated value updates. Business equity shown as our
  share.

## Calendar

Prefilled federal deadlines, with editable reminders (add your state's):

| Date | Item |
| --- | --- |
| Jan 15 | Q4 estimated tax (1040-ES) |
| Jan 31 | 1099-NEC to vendors + IRS; W-2s and Q4 payroll filings (Gusto) |
| Mar 15 | Form 1120-S and Form 1065 due, or extend |
| Apr 15 | Form 1040 (incl. Schedule C), Q1 estimated tax, prior-year IRA contribution deadline |
| Jun 15 | Q2 estimated tax |
| Sep 15 | Q3 estimated tax; extended 1120-S / 1065 due |
| Oct 15 | Extended 1040 due |
| Monthly | Reconcile last month's accounts (~10th) |

## AI assistant

- **Profile**: editable plain-text household context (family, entities,
  ownership, accounts, goals).
- **Documents**: drop zone for past returns, 1099s, K-1s, W-2s, statements.
  Text extracted locally; included in the prompt when relevant.
- **Ledger access**: read-only tools for the model to query totals, categories,
  and balances.
- Data is sent to the API provider per question.

## Fun

- Inbox-zero streaks and a satisfying "all caught up" state.
- Monthly recap card (top categories, biggest changes, savings rate).
- Net-worth milestones.
- Speed: every screen and filter feels instant; keyboard everything.

## Explicitly out of scope

Accrual accounting, bills/accounts payable, purchase orders, estimates, time
tracking, inventory, sales tax, multi-currency, running payroll, e-filing
1099s (export the list; accountant or a filing service files), auto-applied
rules, multi-user, cloud sync, mobile app.

## Migration

- Businesses: the previous software's year-end balance sheet becomes each
  book's opening entry; otherwise opening balances come from bank balances.
- Clients and the last invoice number are entered once.
- Older household history: bank CSV import.
