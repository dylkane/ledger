import { Document, Page, StyleSheet, Text, View, pdf } from "@react-pdf/renderer";
import { date, money } from "../lib/format";

const s = StyleSheet.create({
  page: { paddingVertical: 42, paddingHorizontal: 46, fontSize: 9, fontFamily: "Helvetica", color: "#0f172a" },
  title: { fontSize: 15, fontFamily: "Helvetica-Bold" },
  sub: { color: "#64748b", marginTop: 2 },
  row: { flexDirection: "row", paddingVertical: 3.5, borderBottomWidth: 0.4, borderBottomColor: "#eef2f6" },
  head: { flexDirection: "row", paddingVertical: 5, borderBottomWidth: 1, borderBottomColor: "#cbd5e1", marginTop: 14 },
  th: { fontSize: 7.5, color: "#64748b", fontFamily: "Helvetica-Bold" },
  section: { fontFamily: "Helvetica-Bold", marginTop: 10, paddingVertical: 3 },
  total: { flexDirection: "row", paddingVertical: 4, borderTopWidth: 1, borderTopColor: "#94a3b8", fontFamily: "Helvetica-Bold" },
  num: { textAlign: "right" },
});

function Header({ entity, title, period }: { entity: any; title: string; period: string }) {
  return (
    <View fixed>
      <Text style={s.title}>{entity.name}</Text>
      <Text style={{ fontSize: 11, fontFamily: "Helvetica-Bold", marginTop: 6 }}>{title}</Text>
      <Text style={s.sub}>{period} · Cash basis</Text>
    </View>
  );
}

function Footer() {
  return (
    <Text fixed style={{ position: "absolute", bottom: 22, left: 46, right: 46, fontSize: 7, color: "#94a3b8", textAlign: "right" }}
      render={({ pageNumber, totalPages }) => `Generated ${new Date().toLocaleDateString("en-US")} · Page ${pageNumber} of ${totalPages}`} />
  );
}

export function PnlDoc({ r }: { r: any }) {
  const sections: [string, string, string][] = [["income", "Income", "income"], ["cogs", "Cost of Goods Sold", "cogs"], ["expenses", "Expenses", "expenses"], ["other_income", "Other Income", "other_income"]];
  const cmp = r.compare;
  return (
    <Document title={`${r.entity.name} Profit and Loss`}>
      <Page size="LETTER" style={s.page}>
        <Header entity={r.entity} title="Profit & Loss" period={`${date(r.start, { year: true })} – ${date(r.end, { year: true })}`} />
        <View style={s.head}>
          <Text style={[s.th, { flex: 1 }]}>ACCOUNT</Text>
          <Text style={[s.th, s.num, { width: 90 }]}>AMOUNT</Text>
          {cmp && <Text style={[s.th, s.num, { width: 90 }]}>PRIOR YEAR</Text>}
        </View>
        {sections.map(([k, label, t]) => (r[k]?.length ? (
          <View key={k}>
            <Text style={s.section}>{label}</Text>
            {r[k].map((a: any) => (
              <View key={a.account_id} style={s.row} wrap={false}>
                <Text style={{ flex: 1, paddingLeft: 10 }}>{a.number} {a.name}</Text>
                <Text style={[s.num, { width: 90 }]}>{money(a.amount)}</Text>
                {cmp && <Text style={[s.num, { width: 90, color: "#64748b" }]}>{money(a.prior)}</Text>}
              </View>
            ))}
            <View style={s.total}>
              <Text style={{ flex: 1 }}>Total {label}</Text>
              <Text style={[s.num, { width: 90 }]}>{money(r.totals[t].amount)}</Text>
              {cmp && <Text style={[s.num, { width: 90 }]}>{money(r.totals[t].prior)}</Text>}
            </View>
          </View>
        ) : null))}
        <View style={[s.total, { marginTop: 14, borderTopWidth: 2, borderTopColor: "#0f172a", fontSize: 10.5 }]}>
          <Text style={{ flex: 1 }}>Net Income</Text>
          <Text style={[s.num, { width: 90 }]}>{money(r.totals.net_income.amount)}</Text>
          {cmp && <Text style={[s.num, { width: 90 }]}>{money(r.totals.net_income.prior)}</Text>}
        </View>
        {r.unlabeled > 0 && <Text style={{ marginTop: 14, color: "#b45309" }}>Note: {r.unlabeled} transactions in this period are not yet labeled and are excluded.</Text>}
        <Footer />
      </Page>
    </Document>
  );
}

export function BalanceSheetDoc({ r }: { r: any }) {
  return (
    <Document title={`${r.entity.name} Balance Sheet`}>
      <Page size="LETTER" style={s.page}>
        <Header entity={r.entity} title="Balance Sheet" period={`As of ${date(r.as_of, { year: true })}`} />
        <View style={s.head}><Text style={[s.th, { flex: 1 }]}>ACCOUNT</Text><Text style={[s.th, s.num, { width: 100 }]}>BALANCE</Text></View>
        {([["assets", "Assets"], ["liabilities", "Liabilities"], ["equity", "Equity"]] as const).map(([k, label]) => (
          <View key={k}>
            <Text style={s.section}>{label}</Text>
            {r[k].map((a: any, i: number) => (
              <View key={i} style={s.row} wrap={false}>
                <Text style={{ flex: 1, paddingLeft: 10 }}>{a.number} {a.name}</Text>
                <Text style={[s.num, { width: 100 }]}>{money(a.amount)}</Text>
              </View>
            ))}
            <View style={s.total}><Text style={{ flex: 1 }}>Total {label}</Text><Text style={[s.num, { width: 100 }]}>{money(r.totals[k])}</Text></View>
          </View>
        ))}
        <View style={[s.total, { marginTop: 14, borderTopWidth: 2, borderTopColor: "#0f172a" }]}>
          <Text style={{ flex: 1 }}>Total Liabilities & Equity</Text>
          <Text style={[s.num, { width: 100 }]}>{money(r.totals.liabilities_and_equity)}</Text>
        </View>
        <Footer />
      </Page>
    </Document>
  );
}

export function TrialBalanceDoc({ r }: { r: any }) {
  return (
    <Document title={`${r.entity.name} Trial Balance`}>
      <Page size="LETTER" style={s.page}>
        <Header entity={r.entity} title="Trial Balance" period={`As of ${date(r.as_of, { year: true })}`} />
        <View style={s.head}>
          <Text style={[s.th, { width: 40 }]}>NO.</Text>
          <Text style={[s.th, { flex: 1 }]}>ACCOUNT</Text>
          <Text style={[s.th, { width: 150 }]}>TAX LINE</Text>
          <Text style={[s.th, s.num, { width: 75 }]}>DEBIT</Text>
          <Text style={[s.th, s.num, { width: 75 }]}>CREDIT</Text>
        </View>
        {r.rows.map((a: any) => (
          <View key={a.account_id} style={s.row} wrap={false}>
            <Text style={{ width: 40 }}>{a.number}</Text>
            <Text style={{ flex: 1 }}>{a.name}</Text>
            <Text style={{ width: 150, color: "#64748b", fontSize: 7.5 }}>{a.tax_line ?? ""}</Text>
            <Text style={[s.num, { width: 75 }]}>{a.debit ? money(a.debit) : ""}</Text>
            <Text style={[s.num, { width: 75 }]}>{a.credit ? money(a.credit) : ""}</Text>
          </View>
        ))}
        <View style={s.total}>
          <Text style={{ flex: 1 }}>Total</Text>
          <Text style={[s.num, { width: 75 }]}>{money(r.totals.debit)}</Text>
          <Text style={[s.num, { width: 75 }]}>{money(r.totals.credit)}</Text>
        </View>
        <Footer />
      </Page>
    </Document>
  );
}

export async function toBase64(doc: React.ReactElement): Promise<string> {
  const blob = await pdf(doc as any).toBlob();
  const buf = new Uint8Array(await blob.arrayBuffer());
  let bin = "";
  for (let i = 0; i < buf.length; i += 0x8000) bin += String.fromCharCode(...buf.subarray(i, i + 0x8000));
  return btoa(bin);
}
