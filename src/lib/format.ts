const usd = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD" });
const usd0 = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD", maximumFractionDigits: 0 });

export const money = (cents: number | null | undefined) => usd.format((cents ?? 0) / 100);
export const money0 = (cents: number | null | undefined) => usd0.format(Math.round((cents ?? 0) / 100));

export function compact(cents: number) {
  const d = cents / 100;
  const a = Math.abs(d);
  if (a >= 1_000_000) return `${d < 0 ? "-" : ""}$${(a / 1_000_000).toFixed(a >= 10_000_000 ? 0 : 1)}M`;
  if (a >= 10_000) return `${d < 0 ? "-" : ""}$${Math.round(a / 1000)}k`;
  if (a >= 1000) return `${d < 0 ? "-" : ""}$${(a / 1000).toFixed(1)}k`;
  return usd0.format(d);
}

/** Bank amount (Plaid sign: + = money out) shown as spend or +income. */
export function flow(cents: number) {
  return cents < 0 ? `+${money(-cents)}` : money(cents);
}

export function parseMoney(s: string): number | null {
  const t = s.replace(/[$,\s]/g, "");
  if (t === "" || t === "-" || t === ".") return null;
  const n = Number(t);
  if (!Number.isFinite(n)) return null;
  return Math.round(n * 100);
}

export const centsToInput = (c: number) => (c / 100).toFixed(2);

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

export function date(d: string | null | undefined, opts: { year?: boolean } = {}) {
  if (!d) return "";
  const [y, m, day] = d.slice(0, 10).split("-").map(Number);
  return `${MONTHS[m - 1]} ${day}${opts.year ? `, ${y}` : ""}`;
}

export function monthLabel(ym: string, long = false) {
  const [y, m] = ym.split("-").map(Number);
  const names = long
    ? ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]
    : MONTHS;
  return `${names[m - 1]} ${y}`;
}

export function ago(iso: string | null | undefined) {
  if (!iso) return "never";
  const t = new Date(iso).getTime();
  const s = Math.max(0, (Date.now() - t) / 1000);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} hr ago`;
  return `${Math.floor(s / 86400)} days ago`;
}

export const iso = (d: Date) =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

export function monthRange(ym: string): [string, string] {
  const [y, m] = ym.split("-").map(Number);
  const end = new Date(y, m, 0);
  return [`${ym}-01`, iso(end)];
}

export function addMonths(ym: string, n: number) {
  const [y, m] = ym.split("-").map(Number);
  const d = new Date(y, m - 1 + n, 1);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
}

export const KIND_LABEL: Record<string, string> = {
  expense: "Expense",
  income: "Income",
  transfer: "Transfer",
  owner: "Owner",
  payroll: "Payroll",
  asset: "Asset / saving",
  invoice_payment: "Invoice payment",
};

export const FREQ_LABEL: Record<string, string> = {
  weekly: "Weekly",
  biweekly: "Every 2 weeks",
  semimonthly: "Twice a month",
  monthly: "Monthly",
  quarterly: "Quarterly",
  semiannual: "Every 6 months",
  yearly: "Yearly",
};

export function titleCase(s: string) {
  return s
    .toLowerCase()
    .split(/[_\s]+/)
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1))
    .join(" ");
}
