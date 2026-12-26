// Checks a report's signature. Builds the same bytes as `canonical` in the
// app's cert.rs: keys sorted, no spaces.
import { verifyAsync } from "@noble/ed25519";

type Json = null | boolean | number | string | Json[] | { [k: string]: Json };

export function canonical(v: Json): string {
  if (Array.isArray(v)) return `[${v.map(canonical).join(",")}]`;
  if (v && typeof v === "object") return `{${Object.keys(v).sort().map((k) => `${JSON.stringify(k)}:${canonical(v[k])}`).join(",")}}`;
  return JSON.stringify(v);
}
const bytes = (b64: string) => Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));

export interface Verdict { ok: boolean; title: string; why: string; rows: [string, string][] }
const no = (title: string, why: string): Verdict => ({ ok: false, title, why, rows: [] });

export async function check(text: string): Promise<Verdict> {
  let s: any;
  try { s = JSON.parse(text); } catch { return no("Not a Lastwrite report", "This file is not JSON. If you have the PDF, ask for the signed .json file."); }
  if (s?.report?.format !== "lastwrite-report/1") return no("Not a Lastwrite report", "The file does not have a report in it that this page knows.");
  let valid = false, key: ReturnType<typeof bytes>;
  try {
    key = bytes(s.public_key);
    valid = await verifyAsync(bytes(s.signature), new TextEncoder().encode(canonical(s.report)), key, { zip215: false });
  } catch { return no("Signature unreadable", "The key or signature in this file is damaged."); }
  if (!valid) return no("This report was changed", "The signature does not match the contents. Do not rely on anything it says.");

  const r = s.report, t = r.target ?? {};
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", key));
  const print = [...hash.slice(0, 8)].map((b) => b.toString(16).padStart(2, "0")).join("").toUpperCase().match(/.{4}/g)!.join(" ");
  const n = (x: number) => `${Number(x).toLocaleString("en")} bytes`;
  const rows: [string, string][] = [
    ["Report", r.id], ["Target", t.name], ["Serial number", t.serial], ["Size", n(t.size_bytes)], ["Method", r.method],
    ["Read back", t.kind === "space" ? "" : `${n(r.bytes_verified)}, ${n(r.mismatched_bytes)} wrong`],
    ["Finished", new Date(r.finished_at).toLocaleString("en-GB", { dateStyle: "long", timeStyle: "short" })],
    ["Computer", `${r.computer}. ${r.os}`], ["Limit", (r.limits ?? []).join(" ")], ["Key", print],
  ];
  const ok = r.result === "erased";
  return {
    ok,
    title: ok ? "Valid: erased without errors" : "Valid, but the erase is incomplete",
    why: ok ? "Nothing in this report has changed since it was signed." : "The report is genuine, and it says the erase did not finish cleanly.",
    rows: rows.filter((x) => x[1]),
  };
}
