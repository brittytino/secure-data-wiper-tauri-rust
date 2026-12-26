import { invoke } from "@tauri-apps/api/core";

export interface Drive {
  path: string; model: string; serial: string; size_bytes: number;
  bus: string; media: string; mounts: string[]; blocked: string | null;
}
export interface Volume { mount: string; name: string; file_system: string; total: number; free: number }
export interface Survey { files: number; folders: number; bytes: number; refused: string[] }
export type Method = "zero" | "random" | "three";
export type Job =
  | { kind: "drive"; drive: Drive; method: Method }
  | { kind: "files"; paths: string[]; method: Method }
  | { kind: "space"; mount: string };
export interface Progress {
  phase: string; pass: number; passes: number; done: number; total: number;
  job_done: number; job_total: number; bytes_per_sec: number; detail: string;
}
export interface Report {
  id: string; app_version: string; result: "erased" | "incomplete";
  target: { kind: string; name: string; serial: string; location: string; size_bytes: number; bus: string; media: string };
  method: string; standard: string;
  bytes_written: number; bytes_verified: number; mismatched_bytes: number; unwritable_bytes: number;
  items: number; problems: string[]; limits: string[];
  started_at: string; finished_at: string; duration_secs: number; computer: string; os: string;
}
export interface Checked { signed: { report: Report; public_key: string; signature: string }; key: string; ours: boolean }

export const api = {
  drives: () => invoke<Drive[]>("list_drives"),
  volumes: () => invoke<Volume[]>("list_volumes"),
  survey: (paths: string[]) => invoke<Survey>("survey", { paths }),
  start: (job: Job) => invoke<Checked>("start", { job }),
  cancel: () => invoke<void>("cancel"),
  reports: () => invoke<Checked[]>("list_reports"),
  verify: (path: string) => invoke<Checked>("verify_file", { path }),
  save: (id: string, format: "json" | "pdf") => invoke<boolean>("save_report", { id, format }),
};

/** Decimal units, because that is what is printed on the drive. */
export function size(n: number): string {
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 999.5 && i < units.length - 1) { n /= 1000; i++; }
  return `${i === 0 || n >= 100 ? Math.round(n) : n.toFixed(1).replace(/\.0$/, "")} ${units[i]}`;
}
export function span(secs: number): string {
  if (secs < 60) return `${Math.max(1, Math.round(secs))} s`;
  const m = Math.round(secs / 60);
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${m % 60} min`;
}
export const when = (iso: string) =>
  new Date(iso).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
export const count = (n: number, one: string, many = one + "s") => `${n.toLocaleString()} ${n === 1 ? one : many}`;

export const MEDIA: Record<string, string> = { ssd: "SSD", hdd: "Hard disk", flash: "Flash drive", unknown: "Drive" };
