<script setup lang="ts">
import { computed, ref } from "vue";
import { api, count, size, span, when, MEDIA, type Checked } from "./api";

const props = defineProps<{ checked: Checked; saveable: boolean }>();
const r = computed(() => props.checked.signed.report);
const ok = computed(() => r.value.result === "erased");
const error = ref("");

const heading = computed(() => {
  const k = r.value.target.kind;
  if (!ok.value) return k === "drive" ? "This drive is not fully erased" : "This erase did not finish cleanly";
  return k === "drive" ? "Drive erased" : k === "files" ? `${count(r.value.items, "file")} erased` : "Free space overwritten";
});
const rows = computed(() => {
  const t = r.value.target, x = r.value;
  const out: [string, string][] = [];
  const add = (k: string, v: string) => v && out.push([k, v]);
  if (t.kind === "drive") {
    add("Drive", `${t.name}, ${size(t.size_bytes)}`);
    add("Type", [MEDIA[t.media], t.bus.toUpperCase()].filter(Boolean).join(", "));
  }
  add("Serial number", t.serial);
  add("Location", t.location);
  add("Method", x.method);
  add("Written", size(x.bytes_written));
  if (t.kind !== "space") add("Read back", `${size(x.bytes_verified)}, ${x.mismatched_bytes ? size(x.mismatched_bytes) + " wrong" : "no errors"}`);
  if (x.unwritable_bytes) add("Refused by the drive", size(x.unwritable_bytes));
  add("Finished", `${when(x.finished_at)}, after ${span(x.duration_secs)}`);
  add("Computer", `${x.computer}, ${x.os}`);
  add("Basis", x.standard);
  x.problems.forEach((p) => add("Problem", p));
  x.limits.forEach((p) => add("Limit", p));
  add("Signed with key", `${props.checked.key}${props.checked.ours ? " (this computer)" : ""}`);
  return out;
});
async function save(f: "json" | "pdf") {
  error.value = "";
  try { await api.save(r.value.id, f); } catch (e) { error.value = String(e); }
}
</script>

<template>
  <article class="report">
    <header :class="{ bad: !ok }">
      <h1>{{ heading }}</h1>
      <p>Report {{ r.id }}</p>
    </header>
    <dl><template v-for="([k, v], i) in rows" :key="i"><dt>{{ k }}</dt><dd>{{ v }}</dd></template></dl>
    <p v-if="error" class="error" role="alert">{{ error }}</p>
    <div class="actions">
      <template v-if="saveable">
        <button class="primary" @click="save('json')">Save signed report</button>
        <button @click="save('pdf')">Save PDF</button>
      </template>
      <slot />
    </div>
  </article>
</template>
