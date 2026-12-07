export interface Entity {
  id: number;
  slug: string;
  name: string;
  short_name: string;
  kind: "household" | "s_corp" | "partnership" | "sole_prop";
  color: string;
  ownership_pct: number;
  owners: { name: string; pct: number }[];
  legal_name: string | null;
  address: string | null;
  email: string | null;
  phone: string | null;
  ein: string | null;
  invoice_prefix: string;
  next_invoice_number: number;
  payment_instructions: string;
  invoice_footer: string;
  books_start: string;
  locked_through: string | null;
}

export interface LedgerAccount {
  id: number;
  entity_id: number;
  number: string;
  name: string;
  type: "asset" | "liability" | "equity" | "income" | "expense";
  role: string | null;
  tax_line: string | null;
  group_name: string | null;
  description: string | null;
  active: boolean;
}

export interface Bootstrap {
  entities: Entity[];
  settings: Record<string, any>;
  accounts: LedgerAccount[];
  inbox: { total: number; by_entity: Record<string, number>; backlog: number; flagged: number };
  today: string;
  data_dir: string;
  export_dir: string;
}

export interface Txn {
  id: number;
  date: string;
  amount: number;
  name: string;
  merchant_name: string | null;
  pending: boolean;
  status: "inbox" | "labeled" | "ignored" | "removed";
  flag: string | null;
  plaid_category: string | null;
  plaid_detailed: string | null;
  bank_account_id: number;
  account_name: string;
  account_type: string;
  match_group: string | null;
  logo_url: string | null;
  entity_id: number | null;
  entity_short: string | null;
  entity_color: string | null;
  before_start: boolean;
  entry_id: number | null;
  kind: string | null;
  categories: string | null;
  clients: string | null;
  billable: boolean;
  recurring_name: string | null;
  recurring_frequency: string | null;
  vendor_name: string | null;
  note: string | null;
  attachments: number;
  tags: string | null;
}

export interface Split {
  account_id: number;
  amount: number;
  memo?: string | null;
  client_id?: number | null;
  billable?: boolean;
}

export interface Suggestion {
  source: string;
  kind: string;
  splits: Split[];
  vendor?: string | null;
  recurring_id?: number | null;
  match_txn_id?: number | null;
  note?: string | null;
  count?: number;
  label: string;
  tags?: string[];
}

export interface EntryLine {
  id: number;
  account_id: number;
  account_number: string;
  account_name: string;
  account_type: string;
  amount: number;
  memo: string | null;
  client_id: number | null;
  client_name: string | null;
  billable: boolean;
  is_bank_line: boolean;
  recon_id: number | null;
  billed_on: string | null;
}

export interface Entry {
  id: number;
  entity_id: number;
  date: string;
  memo: string | null;
  source: string;
  kind: string;
  bank_txn_id: number | null;
  vendor_name: string | null;
  recurring_id: number | null;
  recurring_name: string | null;
  invoice_id: number | null;
  invoice_number: string | null;
  note: string | null;
  lines: EntryLine[];
}

export interface TxnDetail extends Txn {
  entry?: Entry;
  suggestion: Suggestion | null;
  match_candidates: (Txn & { account_name: string })[];
  matched_with: Txn[];
  open_invoices: any[];
  attachment_list: { id: number; filename: string; path: string; size: number }[];
  authorized_date: string | null;
  location: any;
  website: string | null;
  ignored_note: string | null;
  tag_list: string[];
}

export interface Client {
  id: number;
  entity_id: number;
  name: string;
  contact_name: string | null;
  email: string | null;
  address: string | null;
  terms_days: number;
  note: string | null;
  active: boolean;
  unbilled_count: number;
  unbilled_total: number;
}
