import { Document, Page, StyleSheet, Text, View, pdf } from "@react-pdf/renderer";
import { date, money } from "../lib/format";

const s = StyleSheet.create({
  page: { padding: 48, fontSize: 9.5, fontFamily: "Helvetica", color: "#0f172a" },
  row: { flexDirection: "row" },
  between: { flexDirection: "row", justifyContent: "space-between" },
  h1: { fontSize: 20, fontFamily: "Helvetica-Bold" },
  muted: { color: "#64748b" },
  label: { fontSize: 7.5, color: "#64748b", letterSpacing: 0.8, marginBottom: 3, fontFamily: "Helvetica-Bold" },
  th: { fontSize: 7.5, color: "#64748b", fontFamily: "Helvetica-Bold", letterSpacing: 0.6, paddingVertical: 6, borderBottomWidth: 1, borderBottomColor: "#e2e8f0" },
  td: { paddingVertical: 6, borderBottomWidth: 0.5, borderBottomColor: "#eef2f6" },
  section: { fontSize: 9, fontFamily: "Helvetica-Bold", marginTop: 18, marginBottom: 2 },
});

export function InvoiceDoc({ inv }: { inv: any }) {
  const e = inv.entity;
  const services = inv.lines.filter((l: any) => l.kind === "service");
  const pass = inv.lines.filter((l: any) => l.kind === "passthrough");
  const passDates = pass.map((l: any) => l.date).filter(Boolean).sort();
  const passRange = passDates.length ? `${date(passDates[0], { year: true })} – ${date(passDates[passDates.length - 1], { year: true })}` : "";
  const accent = e.color ?? "#2563eb";
  return (
    <Document title={`Invoice ${inv.number}`} author={e.name}>
      <Page size="LETTER" style={s.page}>
        <View style={{ height: 4, backgroundColor: accent, marginHorizontal: -48, marginTop: -48, marginBottom: 36 }} />
        <View style={s.between}>
          <View style={{ maxWidth: 260 }}>
            <Text style={s.h1}>{e.legal_name || e.name}</Text>
            {e.address ? <Text style={[s.muted, { marginTop: 4, lineHeight: 1.4 }]}>{e.address}</Text> : null}
            {e.email ? <Text style={s.muted}>{e.email}</Text> : null}
            {e.phone ? <Text style={s.muted}>{e.phone}</Text> : null}
          </View>
          <View style={{ alignItems: "flex-end" }}>
            <Text style={{ fontSize: 24, fontFamily: "Helvetica-Bold", color: accent, letterSpacing: 2 }}>INVOICE</Text>
            <Text style={{ marginTop: 6, fontSize: 11, fontFamily: "Helvetica-Bold" }}>#{inv.number}</Text>
          </View>
        </View>

        <View style={[s.between, { marginTop: 30 }]}>
          <View style={{ maxWidth: 260 }}>
            <Text style={s.label}>BILL TO</Text>
            <Text style={{ fontFamily: "Helvetica-Bold", fontSize: 10.5 }}>{inv.client_name}</Text>
            {inv.client_contact ? <Text>{inv.client_contact}</Text> : null}
            {inv.client_address ? <Text style={[s.muted, { lineHeight: 1.4 }]}>{inv.client_address}</Text> : null}
            {inv.client_email ? <Text style={s.muted}>{inv.client_email}</Text> : null}
          </View>
          <View style={s.row}>
            <View style={{ marginRight: 28 }}>
              <Text style={s.label}>ISSUED</Text>
              <Text>{date(inv.issue_date, { year: true })}</Text>
            </View>
            <View style={{ marginRight: 28 }}>
              <Text style={s.label}>DUE</Text>
              <Text>{date(inv.due_date, { year: true })}</Text>
            </View>
            <View>
              <Text style={s.label}>AMOUNT DUE</Text>
              <Text style={{ fontFamily: "Helvetica-Bold", fontSize: 11 }}>{inv.status === "paid" ? money(0) : money(inv.total)}</Text>
            </View>
          </View>
        </View>

        {services.length > 0 && (
          <View style={{ marginTop: 28 }}>
            <View style={s.row}>
              <Text style={[s.th, { flex: 1 }]}>DESCRIPTION</Text>
              <Text style={[s.th, { width: 50, textAlign: "right" }]}>QTY</Text>
              <Text style={[s.th, { width: 80, textAlign: "right" }]}>RATE</Text>
              <Text style={[s.th, { width: 90, textAlign: "right" }]}>AMOUNT</Text>
            </View>
            {services.map((l: any) => (
              <View key={l.id} style={s.row} wrap={false}>
                <Text style={[s.td, { flex: 1, paddingRight: 8 }]}>{l.description}</Text>
                <Text style={[s.td, { width: 50, textAlign: "right" }]}>{Number(l.quantity).toLocaleString("en-US", { maximumFractionDigits: 2 })}</Text>
                <Text style={[s.td, { width: 80, textAlign: "right" }]}>{money(l.unit_price)}</Text>
                <Text style={[s.td, { width: 90, textAlign: "right" }]}>{money(l.amount)}</Text>
              </View>
            ))}
          </View>
        )}

        {pass.length > 0 && (
          <View style={{ marginTop: 8 }}>
            <Text style={s.section}>Pass-through costs</Text>
            <Text style={[s.muted, { fontSize: 8, marginBottom: 4 }]}>Third-party costs paid on your behalf{passRange ? `, ${passRange}` : ""}{pass.some((l: any) => l.markup_pct > 0) ? "" : ", billed at cost"}.</Text>
            <View style={s.row} fixed>
              <Text style={[s.th, { width: 70 }]}>DATE</Text>
              <Text style={[s.th, { flex: 1 }]}>DESCRIPTION</Text>
              <Text style={[s.th, { width: 90, textAlign: "right" }]}>AMOUNT</Text>
            </View>
            {pass.map((l: any) => (
              <View key={l.id} style={s.row} wrap={false}>
                <Text style={[s.td, { width: 70 }]}>{date(l.date, { year: false })}</Text>
                <Text style={[s.td, { flex: 1, paddingRight: 8 }]}>{l.description}{l.markup_pct > 0 ? ` (+${l.markup_pct}%)` : ""}</Text>
                <Text style={[s.td, { width: 90, textAlign: "right" }]}>{money(l.amount)}</Text>
              </View>
            ))}
          </View>
        )}

        <View style={{ marginTop: 18, alignSelf: "flex-end", width: 240 }}>
          {services.length > 0 && pass.length > 0 && (
            <>
              <View style={[s.between, { paddingVertical: 3 }]}><Text style={s.muted}>Services</Text><Text>{money(inv.services_total)}</Text></View>
              <View style={[s.between, { paddingVertical: 3 }]}><Text style={s.muted}>Pass-through costs</Text><Text>{money(inv.passthrough_total)}</Text></View>
            </>
          )}
          <View style={[s.between, { marginTop: 6, paddingVertical: 8, paddingHorizontal: 10, backgroundColor: `${accent}12`, borderRadius: 4 }]}>
            <Text style={{ fontFamily: "Helvetica-Bold", fontSize: 11 }}>Total due</Text>
            <Text style={{ fontFamily: "Helvetica-Bold", fontSize: 11 }}>{money(inv.total)}</Text>
          </View>
          {inv.status === "paid" && <Text style={{ marginTop: 6, textAlign: "right", color: "#059669", fontFamily: "Helvetica-Bold" }}>PAID {date(inv.paid_at, { year: true })}</Text>}
        </View>

        {inv.memo ? <Text style={{ marginTop: 22, lineHeight: 1.4 }}>{inv.memo}</Text> : null}

        {e.payment_instructions ? (
          <View style={{ marginTop: 24, padding: 12, borderWidth: 1, borderColor: "#e2e8f0", borderRadius: 4 }} wrap={false}>
            <Text style={s.label}>HOW TO PAY</Text>
            <Text style={{ lineHeight: 1.45 }}>{e.payment_instructions}</Text>
          </View>
        ) : null}

        <Text style={[s.muted, { position: "absolute", bottom: 32, left: 48, right: 48, fontSize: 8, textAlign: "center" }]} fixed>
          {e.invoice_footer || `Thank you for your business. ${e.legal_name || e.name}${e.ein ? ` · EIN ${e.ein}` : ""}`}
        </Text>
        <Text style={[s.muted, { position: "absolute", bottom: 20, left: 48, right: 48, fontSize: 7.5, textAlign: "center" }]} fixed
          render={({ pageNumber, totalPages }) => (totalPages > 1 ? `Invoice #${inv.number} · Page ${pageNumber} of ${totalPages}` : "")} />
      </Page>
    </Document>
  );
}

export async function invoicePdfBase64(inv: any): Promise<string> {
  const blob = await pdf(<InvoiceDoc inv={inv} />).toBlob();
  const buf = new Uint8Array(await blob.arrayBuffer());
  let bin = "";
  for (let i = 0; i < buf.length; i += 0x8000) bin += String.fromCharCode(...buf.subarray(i, i + 0x8000));
  return btoa(bin);
}
