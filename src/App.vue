<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { api, count, size, span, when, MEDIA, type Checked, type Drive, type Job, type Method, type Progress, type Survey, type Volume } from "./api";
import Platter from "./Platter.vue";
import ReportView from "./ReportView.vue";

type View = "drives" | "files" | "space" | "reports";
const NAV: [View, string][] = [["drives", "Drives"], ["files", "Files"], ["space", "Free space"], ["reports", "Reports"]];
const METHODS: { id: Method; name: string; note: string; writes: number }[] = [
  { id: "zero", name: "Zeros", note: "One pass. Enough for a modern drive.", writes: 1 },
  { id: "random", name: "Random", note: "One pass. An empty drive looks full of noise.", writes: 1 },
  { id: "three", name: "Three passes", note: "Zeros, ones, random. For policies that ask for it.", writes: 3 },
];

const view = ref<View>("drives");
const error = ref("");
const loading = ref(false);
const method = ref<Method>("zero");
const typed = ref("");

const drives = ref<Drive[]>([]);
const driveId = ref("");
const drive = computed(() => drives.value.find((d) => d.path === driveId.value && !d.blocked));
const code = computed(() => {
  const s = drive.value?.serial.replace(/\s/g, "") ?? "";
  return s.length >= 4 ? s.slice(-4) : "ERASE";
});
const confirmed = computed(() => typed.value.trim().toLowerCase() === code.value.toLowerCase());

const paths = ref<string[]>([]);
const found = ref<Survey>();
const hovering = ref(false);

const volumes = ref<Volume[]>([]);
const mount = ref("");
const volume = computed(() => volumes.value.find((v) => v.mount === mount.value));

const reports = ref<Checked[]>([]);
const shown = ref<Checked>();
const outside = ref(false);

const job = ref<Job>();
const progress = ref<Progress>();
const stopping = ref(false);
const nudge = ref(false);

async function load(v = view.value) {
  loading.value = true;
  try {
    if (v === "drives") {
      drives.value = await api.drives();
      if (!drive.value) driveId.value = "";
    } else if (v === "space") {
      volumes.value = await api.volumes();
      if (!volume.value) mount.value = volumes.value[0]?.mount ?? "";
    } else if (v === "reports") reports.value = await api.reports();
  } catch (e) { error.value = String(e); }
  loading.value = false;
}
function go(v: View) {
  view.value = v;
  error.value = "";
  shown.value = undefined;
  typed.value = "";
  load(v);
}
watch(driveId, () => (typed.value = ""));

async function add(more: string[]) {
  error.value = "";
  paths.value = [...new Set([...paths.value, ...more])];
  await recount();
}
async function recount() {
  try { found.value = paths.value.length ? await api.survey(paths.value) : undefined; }
  catch (e) { error.value = String(e); }
}
async function pick(directory: boolean) {
  const got = await open({ multiple: true, directory });
  if (got) await add(Array.isArray(got) ? got : [got]);
}
function drop(p: string) {
  paths.value = paths.value.filter((x) => x !== p);
  recount();
}

async function run(j: Job) {
  error.value = "";
  progress.value = undefined;
  stopping.value = nudge.value = false;
  job.value = j;
  try {
    shown.value = await api.start(j);
    outside.value = false;
    if (j.kind === "files") { paths.value = []; found.value = undefined; }
  } catch (e) { error.value = String(e); }
  job.value = undefined;
  typed.value = "";
  driveId.value = "";
  if (!shown.value) load();
}
function stop() {
  stopping.value = true;
  api.cancel();
}

const fraction = computed(() => (progress.value?.total ? progress.value.done / progress.value.total : 0));
const overall = computed(() => (progress.value?.job_total ? progress.value.job_done / progress.value.job_total : 0));
const left = computed(() => {
  const p = progress.value;
  return p?.bytes_per_sec ? `About ${span((p.job_total - p.job_done) / p.bytes_per_sec)} left at ${size(p.bytes_per_sec)}/s` : "Working out the time left";
});
const doing = computed(() => {
  const p = progress.value;
  if (stopping.value) return "Stopping";
  if (!p) return job.value?.kind === "drive" ? "Waiting for administrator approval" : "Starting";
  if (job.value?.kind === "files") return p.detail ? `Erasing ${p.detail}` : "Erasing files";
  if (job.value?.kind === "space") return "Filling free space";
  if (p.phase === "verify") return "Reading everything back";
  return p.passes > 1 ? `Overwriting, pass ${p.pass} of ${p.passes}` : "Overwriting";
});
const subject = computed(() => {
  const j = job.value;
  return !j ? "" : j.kind === "drive" ? `${j.drive.model}, ${size(j.drive.size_bytes)}` : j.kind === "space" ? j.mount : "Files and folders";
});

async function check() {
  error.value = "";
  const f = await open({ filters: [{ name: "Signed report", extensions: ["json"] }] });
  if (typeof f !== "string") return;
  try { shown.value = await api.verify(f); outside.value = true; } catch (e) { error.value = String(e); }
}

onMounted(() => {
  load();
  listen<Progress>("progress", (e) => (progress.value = e.payload));
  listen("close-blocked", () => (nudge.value = true));
  getCurrentWebview().onDragDropEvent(({ payload: p }) => {
    hovering.value = view.value === "files" && !job.value && (p.type === "enter" || p.type === "over");
    if (p.type === "drop" && view.value === "files" && !job.value && !shown.value) add(p.paths);
  });
});
</script>

<template>
  <div class="app">
    <nav aria-label="Main">
      <p class="brand"><img src="/icon.svg" alt="" />Lastwrite</p>
      <button v-for="[id, label] in NAV" :key="id" :disabled="!!job" :aria-current="view === id ? 'page' : undefined" @click="go(id)">{{ label }}</button>
    </nav>

    <main v-if="job" class="running" aria-live="polite">
      <Platter :progress="fraction" :phase="progress?.phase ?? 'write'" :live="!!progress && !stopping" />
      <div>
        <p class="percent">{{ Math.floor(overall * 100) }}<span>%</span></p>
        <h1>{{ doing }}</h1>
        <p>{{ subject }}</p>
        <div class="bar" role="progressbar" :aria-valuenow="Math.floor(overall * 100)" aria-valuemin="0" aria-valuemax="100"><i :style="{ width: overall * 100 + '%' }"></i></div>
        <p class="quiet">{{ progress ? left : "Nothing has been written yet" }}</p>
        <p v-if="nudge" class="error" role="alert">Stop the erase before closing the window.</p>
        <button :disabled="stopping" @click="stop">Stop</button>
      </div>
    </main>

    <main v-else-if="shown">
      <p v-if="outside" class="good">The signature is valid. This report has not been changed since it was signed.</p>
      <ReportView :checked="shown" :saveable="!outside">
        <button @click="go(view)">{{ view === "reports" ? "Back to reports" : "Done" }}</button>
      </ReportView>
    </main>

    <main v-else>
      <p v-if="error" class="error" role="alert">{{ error }}</p>

      <template v-if="view === 'drives'">
        <header class="top"><h1>Choose a drive to erase</h1><button :disabled="loading" @click="load()">{{ loading ? "Looking" : "Refresh" }}</button></header>
        <div class="split">
          <div class="list" role="radiogroup" aria-label="Drives">
            <label v-for="d in drives" :key="d.path" :class="{ off: d.blocked }">
              <input v-model="driveId" type="radio" name="drive" :value="d.path" :disabled="!!d.blocked" />
              <span><b>{{ d.model }}</b><small>{{ [MEDIA[d.media], d.bus.toUpperCase(), d.path].filter(Boolean).join(", ") }}</small><small v-if="d.blocked">{{ d.blocked }}</small></span>
              <strong>{{ size(d.size_bytes) }}</strong>
            </label>
            <p v-if="!loading && !drives.length" class="empty">No drives found. Connect one and refresh.</p>
          </div>
          <section v-if="drive" class="plan">
            <h2>Erase {{ drive.model }}</h2>
            <p v-if="drive.mounts.length">In use now as {{ drive.mounts.join(", ") }}. It will be unmounted first.</p>
            <fieldset><legend>Write</legend>
              <label v-for="m in METHODS" :key="m.id"><input v-model="method" type="radio" name="method" :value="m.id" /><span><b>{{ m.name }}</b><small>{{ m.note }}</small></span></label>
            </fieldset>
            <p v-if="drive.media !== 'hdd'" class="note">Flash storage keeps spare areas that no software can reach. For secrets, also use the maker's secure-erase tool, or destroy the drive.</p>
            <form @submit.prevent="confirmed && run({ kind: 'drive', drive, method })">
              <label for="confirm">{{ code === "ERASE" ? "Type ERASE to confirm" : `Type ${code}, the end of its serial number` }}</label>
              <input id="confirm" v-model="typed" autocomplete="off" spellcheck="false" />
              <button class="primary" :disabled="!confirmed">Erase {{ size(drive.size_bytes) }}</button>
            </form>
          </section>
          <section v-else class="plan blank"><p>Pick a drive to see its options. The drive your system runs from is always locked.</p></section>
        </div>
      </template>

      <template v-else-if="view === 'files'">
        <header class="top"><h1>Erase files and folders</h1></header>
        <div class="well" :class="{ hovering }">
          <p>Drop files here, or</p><button @click="pick(false)">Choose files</button><button @click="pick(true)">Choose folders</button>
        </div>
        <ul v-if="paths.length" class="paths"><li v-for="p in paths" :key="p"><span>{{ p }}</span><button :aria-label="`Remove ${p}`" @click="drop(p)">Remove</button></li></ul>
        <template v-if="found">
          <p v-for="r in found.refused" :key="r" class="error">{{ r }}</p>
          <fieldset class="row"><legend>Write</legend>
            <label v-for="m in METHODS" :key="m.id"><input v-model="method" type="radio" name="method" :value="m.id" /><span><b>{{ m.name }}</b></span></label>
          </fieldset>
          <p class="note">Works best on hard disks. SSDs, snapshots and backups can keep older copies that this cannot reach.</p>
          <button class="primary" :disabled="!!found.refused.length" @click="run({ kind: 'files', paths, method })">Erase {{ count(found.files, "file") }}, {{ size(found.bytes) }}</button>
          <p class="quiet">There is no undo.</p>
        </template>
      </template>

      <template v-else-if="view === 'space'">
        <header class="top"><h1>Overwrite free space</h1><button :disabled="loading" @click="load()">Refresh</button></header>
        <p class="lead">Files you deleted earlier stay readable until something replaces them. This fills the unused part of a volume with random data, then gives the space back. Your files are not touched.</p>
        <div class="list" role="radiogroup" aria-label="Volumes">
          <label v-for="v in volumes" :key="v.mount"><input v-model="mount" type="radio" name="volume" :value="v.mount" />
            <span><b>{{ v.mount }}</b><small>{{ [v.name, v.file_system].filter(Boolean).join(", ") }}</small><i class="use"><i :style="{ width: (1 - v.free / v.total) * 100 + '%' }"></i></i></span>
            <strong>{{ size(v.free) }} free</strong></label>
        </div>
        <button v-if="volume" class="primary" @click="run({ kind: 'space', mount })">Overwrite {{ size(volume.free) }}</button>
        <p class="quiet">The volume will be nearly full while this runs.</p>
      </template>

      <template v-else>
        <header class="top"><h1>Reports</h1><button @click="check">Check a report file</button></header>
        <div v-if="reports.length" class="list">
          <button v-for="c in reports" :key="c.signed.report.id" class="item" @click="shown = c; outside = false">
            <span><b>{{ c.signed.report.target.name }}</b><small>{{ when(c.signed.report.finished_at) }}, {{ c.signed.report.id }}</small></span>
            <strong :class="{ bad: c.signed.report.result !== 'erased' }">{{ c.signed.report.result === "erased" ? "Erased" : "Incomplete" }}</strong>
          </button>
        </div>
        <p v-else-if="!loading" class="empty">Each erase leaves a signed report here. You have not erased anything yet.</p>
      </template>
    </main>
  </div>
</template>
