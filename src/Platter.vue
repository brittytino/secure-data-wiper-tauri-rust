<script setup lang="ts">
// The drive as a platter. Recorded tracks are wiped from the outer edge
// inwards while writing; checking redraws each track as one clean line.
import { onBeforeUnmount, onMounted, ref, watch } from "vue";

const props = defineProps<{ progress: number; phase: string; live: boolean }>();
const canvas = ref<HTMLCanvasElement>();
const TRACKS = 34;
const still = matchMedia("(prefers-reduced-motion: reduce)");

// Fixed pseudo-random sectors, so the pattern does not flicker
const tracks = Array.from({ length: TRACKS }, (_, t) => {
  const arcs: [number, number][] = [];
  let a = 0, s = t * 7919 + 13;
  while (a < Math.PI * 2) {
    s = (s * 1103515245 + 12345) & 0x7fffffff;
    const len = 0.05 + ((s >> 8) % 100) / 180;
    if ((s >> 16) % 4) arcs.push([a, Math.min(a + len, Math.PI * 2)]);
    a += len + 0.03;
  }
  return arcs;
});

let frame = 0, angle = 0, shown = 0, before = 0;
function draw(now: number) {
  const el = canvas.value;
  if (!el) return;
  const dt = Math.min(50, now - before);
  before = now;
  const box = el.clientWidth, dpr = devicePixelRatio || 1;
  if (el.width !== Math.round(box * dpr)) el.width = el.height = Math.round(box * dpr);
  const g = el.getContext("2d")!;
  const css = getComputedStyle(el);
  const ink = css.color, accent = css.getPropertyValue("--oxide"), rule = css.getPropertyValue("--rule"), disc = css.getPropertyValue("--panel");
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.clearRect(0, 0, box, box);
  const c = box / 2, outer = c - 6, inner = outer * 0.32, step = (outer - inner) / TRACKS;
  shown = still.matches ? props.progress : shown + (props.progress - shown) * 0.12;
  if (props.live && !still.matches) angle += dt * 0.0011;

  g.fillStyle = disc;
  g.beginPath(); g.arc(c, c, outer + 4, 0, 7); g.fill();
  g.strokeStyle = rule; g.lineWidth = 1; g.stroke();
  const at = shown * TRACKS;
  tracks.forEach((arcs, i) => {
    const r = outer - (i + 0.5) * step;
    const passed = i < Math.floor(at), current = props.live && i === Math.floor(at);
    const whole = props.phase === "verify" ? passed : false;
    const data = props.phase === "write" ? !passed && !current : false;
    if (current) { g.strokeStyle = accent; g.lineWidth = Math.max(2, step * 0.8); g.beginPath(); g.arc(c, c, r, 0, 7); g.stroke(); return; }
    if (whole) { g.strokeStyle = ink; g.lineWidth = 1; g.beginPath(); g.arc(c, c, r, 0, 7); g.stroke(); return; }
    if (!data) return;
    g.strokeStyle = ink; g.lineWidth = step * 0.55;
    for (const [a, b] of arcs) { g.beginPath(); g.arc(c, c, r, a + angle, b + angle); g.stroke(); }
  });
  g.fillStyle = css.getPropertyValue("--bg");
  g.beginPath(); g.arc(c, c, inner * 0.78, 0, 7); g.fill();
  g.strokeStyle = rule; g.lineWidth = 1; g.stroke();
  frame = requestAnimationFrame(draw);
}
watch(() => props.phase, () => (shown = 0));
onMounted(() => (frame = requestAnimationFrame(draw)));
onBeforeUnmount(() => cancelAnimationFrame(frame));
</script>

<template><canvas ref="canvas" class="platter" aria-hidden="true"></canvas></template>
