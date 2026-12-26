// Takes the website's pictures of the app: the real interface, with sample
// drives in place of the backend. Run `npm run dev` first.
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
const out = process.argv[2] ?? "site/public/shots";

const backend = () => {
  const drive = (path, model, serial, size_bytes, bus, media, mounts, blocked = null) => ({ path, model, serial, size_bytes, bus, media, mounts, blocked });
  const drives = [
    drive("/dev/nvme0n1", "Samsung SSD 980 PRO", "S5GXNF0R1234", 1000204886016, "nvme", "ssd", ["/"], "Linux is running from this drive."),
    drive("/dev/sda", "WDC WD20EZBX", "WD-WX42A9107K3E", 2000398934016, "sata", "hdd", ["/media/old-backup"]),
    drive("/dev/sdb", "SanDisk Ultra", "4C5300012908", 61530439680, "usb", "flash", ["/media/SANDISK"]),
  ];
  const checked = (id, target, extra) => ({
    ours: true, key: "7C1E 40B9 A2D6 93F5",
    signed: { public_key: "", signature: "", report: {
      id, app_version: "1.0.0", result: "erased", target: { serial: "", location: "", bus: "", media: "", ...target },
      method: "1 pass, zeros", standard: "Overwrite and full read-back, as described for Clear in NIST SP 800-88",
      bytes_written: target.size_bytes, bytes_verified: target.size_bytes, mismatched_bytes: 0, unwritable_bytes: 0, items: 1,
      problems: [], limits: ["Sectors the drive retired before this erase cannot be reached by software."],
      started_at: "2026-11-14T08:02:11Z", finished_at: "2026-11-14T14:31:40Z", duration_secs: 23369, computer: "workbench", os: "Linux (Ubuntu 24.04)", ...extra } },
  });
  const done = checked("LW-8F21C4-09BD7E", { kind: "drive", name: "WDC WD20EZBX", serial: "WD-WX42A9107K3E", location: "/dev/sda", size_bytes: 2000398934016, bus: "sata", media: "hdd" });
  const cbs = {}; let n = 0; const on = {};
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
    transformCallback(f) { cbs[++n] = f; return n; },
    async invoke(cmd, a) {
      if (cmd === "plugin:event|listen") { on[a.event] = cbs[a.handler]; return 1; }
      if (cmd === "plugin:dialog|open") return ["/home/ana/Documents/Tax 2019", "/home/ana/Desktop/passport-scan.pdf"];
      if (cmd === "list_drives") return drives;
      if (cmd === "list_volumes") return [{ mount: "/", name: "/dev/nvme0n1p2", file_system: "ext4", total: 982e9, free: 411e9 }, { mount: "/media/old-backup", name: "/dev/sda1", file_system: "ntfs", total: 2e12, free: 640e9 }];
      if (cmd === "survey") return { files: 214, folders: 9, bytes: 486e6, refused: [] };
      if (cmd === "list_reports") return [done,
        checked("LW-51A0E3-C2778B", { kind: "files", name: "Files and folders", size_bytes: 486e6 }, { finished_at: "2026-11-12T17:20:03Z" }),
        checked("LW-0D94F6-3AE815", { kind: "drive", name: "Seagate ST1000", size_bytes: 1e12 }, { finished_at: "2026-11-09T10:44:52Z", result: "incomplete" })];
      if (cmd === "start") return new Promise((ok) => {
        window.finish = () => ok(done);
        window.progress = (phase, f, job) => on.progress({ payload: { phase, pass: 1, passes: 1, done: f * 2e12, total: 2e12, job_done: job * 4e12, job_total: 4e12, bytes_per_sec: 171e6, detail: "" } });
      });
    },
  };
};

const browser = await chromium.launch();
for (const scheme of ["light", "dark"]) {
  const page = await browser.newPage({ viewport: { width: 1080, height: 720 }, deviceScaleFactor: 2, colorScheme: scheme, locale: "en-GB", timezoneId: "UTC" });
  page.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
  await page.addInitScript(backend);
  await page.goto("http://localhost:1420");
  const shot = async (n) => {
    await page.mouse.move(700, 715);
    await page.waitForTimeout(300);
    await page.screenshot({ path: `${out}/${n}-${scheme}.png` });
  };
  const nav = (n) => page.click(`nav >> text="${n}"`);
  await page.click("text=WDC WD20EZBX");
  await page.fill("#confirm", "7K3E");
  await page.evaluate(() => document.activeElement.blur());
  await page.waitForTimeout(250);
  await shot("drives");
  await nav("Files"); await page.click("text=Choose files"); await page.waitForSelector("text=Erase 214 files"); await shot("files");
  await nav("Free space"); await page.waitForSelector("text=411 GB free"); await shot("space");
  await nav("Reports"); await page.waitForSelector("text=Seagate"); await shot("reports");
  await nav("Drives"); await page.click("text=WDC WD20EZBX"); await page.fill("#confirm", "7K3E"); await page.click("text=Erase 2 TB");
  await page.evaluate(() => window.progress("write", 0.58, 0.29)); await page.waitForTimeout(1200); await shot("erasing");
  await page.evaluate(() => window.progress("verify", 0.44, 0.72)); await page.waitForTimeout(1200); await shot("checking");
  await page.evaluate(() => window.finish()); await page.waitForSelector("text=Drive erased"); await shot("report");
  await page.setViewportSize({ width: 760, height: 560 }); await page.click("text=Done"); await page.click("text=SanDisk Ultra"); await page.waitForTimeout(200); await shot("narrow");
}
await browser.close();
