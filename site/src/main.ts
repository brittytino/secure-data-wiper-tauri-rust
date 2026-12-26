import { check, type Verdict } from "./report";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const REPO = "brittytino/secure-data-wiper-tauri-rust";
const RELEASES = `https://github.com/${REPO}/releases`;
const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
const el = (tag: string, text = "", cls = "") => Object.assign(document.createElement(tag), { textContent: text, className: cls });

// Downloads. The links work without the API; it only adds the version and sizes
interface System { name: string; ua: RegExp; main: [string, string]; more: [string, string][]; note: string }
const SYSTEMS: System[] = [
  {
    name: "Windows", ua: /Windows/, main: ["windows-x64.exe", "Installer"],
    more: [["windows-x64.msi", "MSI package"], ["windows-arm64.exe", "Installer for ARM"], ["windows-arm64.msi", "MSI package, ARM"]],
    note: "Windows 10 and 11. When SmartScreen appears, choose More info, then Run anyway.",
  },
  {
    name: "macOS", ua: /Mac/, main: ["macos.dmg", "Disk image"], more: [],
    note: "macOS 10.15 and later, Intel and Apple silicon. Open it once, then allow it in System Settings, under Privacy & Security, with Open Anyway.",
  },
  {
    name: "Linux", ua: /Linux/, main: ["linux-x64.AppImage", "AppImage"],
    more: [["linux-x64.deb", "Debian, Ubuntu"], ["linux-x64.rpm", "Fedora, openSUSE"], ["linux-arm64.AppImage", "AppImage, ARM"], ["linux-arm64.deb", "Debian, Ubuntu, ARM"], ["linux-arm64.rpm", "Fedora, openSUSE, ARM"]],
    note: "Make the AppImage executable, then open it. Erasing whole drives needs polkit, which most desktops have.",
  },
];
const url = (f: string) => `${RELEASES}/latest/download/lastwrite-${f}`;
const mobile = /Android|iPhone|iPad/.test(navigator.userAgent) || (/Mac/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);
const here = mobile ? undefined : SYSTEMS.find((s) => s.ua.test(navigator.userAgent));

const sizes = new Map<string, HTMLElement>();
function link(f: string, text: string, cls = "") {
  const a = Object.assign(document.createElement("a"), { href: url(f), className: cls }), size = el("span");
  a.append(el("span", text), size);
  sizes.set(`lastwrite-${f}`, size);
  return a;
}
for (const s of SYSTEMS) {
  const box = el("div"), list = el("ul");
  s.more.forEach(([f, t]) => { const li = el("li"); li.append(link(f, t)); list.append(li); });
  box.append(el("h3", s.name), link(s.main[0], s.main[1], "button"), ...(s.more.length ? [list] : []), el("p", s.note, "small"));
  $("systems").append(box);
}
if (here) {
  const a = $<HTMLAnchorElement>("main-download");
  a.href = url(here.main[0]);
  a.textContent = `Download for ${here.name}`;
  // Also goes to the notes about opening it for the first time
  a.addEventListener("click", () => setTimeout(() => $("download").scrollIntoView(), 400));
} else if (mobile) $("main-note").textContent = "Free, for Windows, macOS and Linux computers.";
fetch(`https://api.github.com/repos/${REPO}/releases/latest`).then((r) => (r.ok ? r.json() : null)).then((r) => {
  if (!r) return;
  const v = String(r.tag_name).replace(/^v/, "");
  $("version").textContent = v;
  if (!mobile) $("main-note").textContent = `Version ${v}. Free, for Windows, macOS and Linux.`;
  for (const a of r.assets) {
    const e = sizes.get(a.name);
    if (e) e.textContent = `${Math.max(1, Math.round(a.size / 1e6))} MB`;
  }
}).catch(() => {});

// Screens of the app
const SHOTS: [string, string, string][] = [
  ["drives", "Choose", "The drive your system runs from is locked. The end of the serial number is the final check."],
  ["erasing", "Overwrite", "Tracks disappear from the outside in as the write moves along."],
  ["checking", "Read back", "Each checked track is redrawn as one clean line."],
  ["report", "Report", "Save it as a PDF, or as the signed file."],
  ["files", "Files", "For when only some of it has to go."],
  ["space", "Free space", "For things you deleted before you had Lastwrite."],
];
const img = $<HTMLImageElement>("shot-img"), tabs = $("tabs");
function pick(i: number, animate = true) {
  const [id, name, text] = SHOTS[i];
  [...tabs.children].forEach((b, j) => {
    b.setAttribute("aria-selected", String(i === j));
    (b as HTMLElement).tabIndex = i === j ? 0 : -1;
  });
  img.classList.remove("in");
  $("shot-dark").setAttribute("srcset", `/shots/${id}-dark.webp`);
  img.src = `/shots/${id}-light.webp`;
  img.alt = `Lastwrite, ${name} screen. ${text}`;
  $("shot-text").textContent = `${text} Shown with sample drives.`;
  if (animate) {
    void img.offsetWidth; // restarts the animation
    img.classList.add("in");
  }
}
SHOTS.forEach(([, name], i) => {
  const b = el("button", name);
  b.setAttribute("role", "tab");
  b.setAttribute("aria-controls", "shot");
  b.onclick = () => pick(i);
  b.onkeydown = (e) => {
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (!step) return;
    const n = (i + step + SHOTS.length) % SHOTS.length;
    pick(n);
    (tabs.children[n] as HTMLElement).focus();
  };
  tabs.append(b);
});
img.loading = "lazy";
pick(1, false);

// The report checker. Everything from the file is set as text, never as markup
const slip = $("slip");
function show(v: Verdict) {
  const head = el("div", "", v.ok ? "ok" : "no"), list = el("dl");
  head.append(el("h3", v.title), el("p", v.why, "why"));
  v.rows.forEach(([k, x]) => list.append(el("dt", k), el("dd", String(x))));
  slip.className = "slip full";
  slip.replaceChildren(head, ...(v.rows.length ? [list] : []));
}
const read = async (f?: File) => { if (f) show(await check(f.size < 1e6 ? await f.text() : "")); };
const file = $<HTMLInputElement>("file");
file.onchange = async () => { await read(file.files?.[0]); file.value = ""; };
const sample = () => fetch("/sample-report.json").then((r) => r.text());
$("try").onclick = async () => show(await check(await sample()));
$("tamper").onclick = async () => show(await check((await sample()).replace("SAMPLE-0000", "SAMPLE-0001")));
slip.ondragover = (e) => { e.preventDefault(); slip.classList.add("over"); };
slip.ondragleave = () => slip.classList.remove("over");
slip.ondrop = (e) => { e.preventDefault(); slip.classList.remove("over"); read(e.dataTransfer?.files[0]); };

// Scrolling: the ground goes from oxide to blank as the drive is wiped
const stage = $("stage"), view = $("view"), hero = $("hero"), steps = [...document.querySelectorAll<HTMLElement>(".step")];
const mix = (a: number[], b: number[], t: number) => `rgb(${a.map((x, i) => Math.round(x + (b[i] - x) * t)).join(" ")})`;
/** 0 at the top, then 1, 2, 3 as each step's words reach the middle of the screen. */
function position() {
  const y = scrollY, marks = [0, ...steps.map((e) => e.offsetTop + (e.offsetHeight - innerHeight) / 2)];
  for (let i = 1; i < marks.length; i++) {
    if (y < marks[i]) return Math.max(0, i - 1 + (y - marks[i - 1]) / (marks[i] - marks[i - 1]));
  }
  return marks.length - 1;
}
let s = position(), onscreen = true, last = performance.now();
let drive: { set(s: number, dt: number): void; resize(): void } | undefined;
function paint(now: number) {
  const dt = Math.min(0.05, Math.max(0, now - last) / 1000), to = position();
  last = now;
  s = still ? to : s + (to - s) * (1 - Math.exp(-dt * 9));
  stage.style.setProperty("--ground", mix([240, 80, 42], [255, 255, 255], Math.min(1, Math.max(0, (s - 0.4) / 0.75))));
  hero.style.opacity = String(Math.max(0, 1 - s * 2.2));
  drive?.set(s, dt);
  if (onscreen) requestAnimationFrame(paint);
}
new IntersectionObserver(([e]) => {
  const start = e.isIntersecting && !onscreen;
  onscreen = e.isIntersecting;
  if (start) { last = performance.now(); requestAnimationFrame(paint); }
}).observe(stage);
requestAnimationFrame(paint);
const bar = document.querySelector(".bar")!;
const solid = () => bar.classList.toggle("solid", scrollY > innerHeight * 0.9);
addEventListener("scroll", solid, { passive: true });
solid();

const risers = new IntersectionObserver((es) => es.forEach((e) => {
  if (e.isIntersecting) { e.target.classList.add("seen"); risers.unobserve(e.target); }
}), { rootMargin: "0px 0px -8% 0px" });
document.querySelectorAll(".band > h2, #shot, .table, .systems > div, .slip").forEach((e) => {
  // Only what is still below the fold, so nothing visible blinks out
  if (e.getBoundingClientRect().top > innerHeight) { e.classList.add("rise"); risers.observe(e); }
});

// The 3D drive arrives after the words. Without WebGL the still picture stays
Promise.all([import("./drive"), document.fonts.load('700 40px "Archivo Variable"')]).then(([m]) => {
  drive = m.createDrive(view, still);
  new ResizeObserver(() => drive!.resize()).observe(view);
  drive.set(s, 0);
  view.classList.add("live");
}).catch(() => { drive = undefined; });
